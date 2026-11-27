# Chonk verifier in the zkVM guest: plan

Plan for `CHONK_VERIFIER_REQUIREMENTS.md`, written on 2026-11-19. It takes the
decisions that document leaves open, records what was checked to take them, and orders the work in
four milestones. This is prototyping: nothing is wired into CI. The results go in a separate report.

## Contents

1. [Decisions](#1-decisions)
2. [What was checked for this plan](#2-what-was-checked-for-this-plan)
3. [Design](#3-design)
4. [Milestones](#4-milestones)
5. [Measurements and the report](#5-measurements-and-the-report)
6. [Keeping in step with bb](#6-keeping-in-step-with-bb)
7. [Risks](#7-risks)
8. [Order of commits](#8-order-of-commits)

## 1. Decisions

The user decided the rows marked (user) on 2026-11-19.

| Decision                   | Choice                                                                                                                                                                                                                       | Main reason                                                                                                                                                                        |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Extract, depend or rewrite | **Extract**: copy bb-ref's verify path into a new crate and adapt it. Files keep bb-ref's names and order so its later changes can be ported by diff.                                                                        | bb-ref is `std`, threaded, needs Rust 1.91 and builds C++ (`ipc-runtime`); its verify path is about a fifth of it and already separated from arkworks by two traits (section 2.1). |
| Arithmetic (user)          | **The guest's own types from the first version**: `avm-sim-crypto`'s `Fr` and Grumpkin `Point`, and a new `Fq` and G1 built the same way. Each uses the zkVM's precompile where there is one and software elsewhere. No arkworks stage. | One code path natively and in the guests, and the first guest number already has the precompiles the guest has today.                                                              |
| Where it lives             | New crate `crates/avm-sim-chonk` (`no_std` + `alloc`); primitives in `avm-sim-crypto`; a second binary in each of `zisk/program` and `sp1/program`.                                                                           | The pinned proofs do not belong to the corpus transactions, so there is nothing to bind yet, and a separate binary cannot change the AVM guest's steps (requirement 7).             |
| Pairings                   | Three separate checks first (as bb's native verifier). Milestone 4: aggregate the three pairs of a proof, and all proofs of a batch, into **one** check with bb's `aggregate_multiple`.                                       | One check per batch is 2 Miller loops and 1 final exponentiation whatever the batch size; aggregating costs two small G1 multiplications and a few hashes per proof.                |
| Library support            | ZisK: `ziskos::zisklib::pairing_batch_bn254` and the curve syscalls; zisklib has no BN254 MSM. SP1: `substrate-bn-succinct-rs` 0.6.1 for the pairing, `sp1-lib` syscalls for G1. Both behind a trait the program implements. | Both exist and build `no_std` (section 2.2). The MSM is ours for both curves and both zkVMs.                                                                                       |
| Test vectors (user)        | Generated on demand by a script for all 11 flows; **two committed** (one per kernel kind, about 215 KB) so the default test run verifies real proofs. Tampered variants are made by code, not stored.                        | Proofs are zero-knowledge, so regenerating never reproduces the same bytes.                                                                                                         |
| Measurement (user)         | **Execution only**: steps in ZisK and cycles in SP1. No proving until asked; requirement 9 waits.                                                                                                                             | The step count already tells how many segments a proof would have.                                                                                                                  |
| TripleIPA (user)           | **Deferred entirely**: the check is not coded, on the host either, and nothing tests that part. The verifier returns the claim and the proof's IPA fields as they are.                                                        | Out of scope for this work.                                                                                                                                                         |
| CI (user)                  | **None.** The scripts are run by hand.                                                                                                                                                                                        | Prototyping.                                                                                                                                                                        |

## 2. What was checked for this plan

### 2.1 bb-ref's verify path

Read at `acae7e3`:

- **The verifier is generic over three traits**: `FieldLike`, `GroupLike` and `Curve` (`src/base/field.rs`,
  `group.rs`). They exist so one body serves the native and the in-circuit verifier. For this work
  they are where the arithmetic is swapped: the verify-path files name arkworks directly in about 20
  places (`codec.rs`, `pcs.rs`, `sumcheck.rs`, `vk.rs`), everything else goes through the traits.
- **The traits are tied to arkworks in one place**: `FieldLike::Native: PrimeField<BigInt = U256>`,
  with the circuit-only parts (`Ctx`, `from_witness`, `fix`, `assert_equal`) as no-ops natively. The
  guest's types cannot implement the traits until that bound and those parts are removed.
- **Two fields do the work, not one.** The ECCVM's sumcheck and relations run over Grumpkin's scalar
  field, BN254's base field `Fq`; the joint sumcheck runs over `Fr`. Grumpkin points have `Fr`
  coordinates and `Fq` scalars; G1 points the reverse. The guest has `Fr` only.
- **What has to change for the guest**: `std` to `core`/`alloc`; the `LazyLock` constants of the
  relations and of the small-integer table; `format!` labels (the transcript does not hash labels,
  so the guest can drop them); one `unsafe` transmute (`translator/mod.rs`), which the workspace
  forbids; `eprintln!`; and the `assert!`s on malformed input (off-curve points, non-canonical
  fields, short proofs), which must become errors so a bad proof is a verdict, not a panic.
- **Verifier and prover share files.** `sumcheck.rs` is 2,567 lines of which the verifier is the
  first 600; `pcs.rs` 1,100 of which 580; `merge.rs`, `batched.rs`, `translator/proof.rs` and
  `ipa.rs` each hold both. The rayon uses are all on the prover side.
- **Rust version.** bb-ref needs 1.91 for `carrying_add` in its hand-written field kernels, which
  are not taken. The extracted code has to build on the workspace's 1.89 and both guest toolchains;
  this is confirmed at extraction.

### 2.2 zkVM library support

- **ZisK.** `ziskos::zisklib` is compiled with default features off: the guest already calls
  `zisklib::fcall_uint256_inv_mod`. Its BN254 module has `add_bn254`, `dbl_bn254`, `scalar_mul_bn254`,
  `is_on_curve_bn254`, `pairing_batch_bn254` and `pairing_check_safe_bn254`. It has **no BN254 MSM**
  (`g1_msm` is BLS12-381 only, correcting the requirements). The unchecked pairing functions require
  points that are on the curve, in the subgroup, not the identity and canonical. ZisK's `poseidon2`
  syscall is over Goldilocks and does not help.
- **SP1.** `sp1-lib` 6.10.0 has `syscall_bn254_add`, `syscall_bn254_double`, `syscall_bn254_fp_*`,
  `syscall_bn254_fp2_*` and `syscall_uint256_mulmod`. `substrate-bn-succinct-rs` 0.6.1 (crates.io,
  already in `sp1/script`'s lockfile) is `no_std`, has `pairing_batch`, and uses those syscalls and
  SP1's unconstrained mode for inverses when `target_os = "zkvm"`.
- **A constraint that follows**: ZisK's target is also `target_os = "zkvm"`, so
  `substrate-bn-succinct-rs` must only ever be a dependency of the SP1 program, never of a workspace
  crate the ZisK guest builds.
- **The mod-mul helpers already take a modulus**: `mul_mod(a, b, m)` in `avm-sim-crypto`'s `zisk.rs`
  and `sp1.rs`, and `Request::InverseMod { value, modulus }` in the advice interface. `Fq` needs no
  new syscall binding for multiplication or inversion.
- **Flows and VKs.** The 11 flows use two hiding kernel VKs: one for the four private-only flows, one
  for the seven with public calls (the protocol's `HIDING_KERNEL_TO_ROLLUP` and `_TO_PUBLIC`). The
  "another flow's VK" test therefore uses a flow of the other kind.

### 2.3 What one verification does

Counted natively with a copy of bb-ref instrumented in the scratchpad (21 lines: a counter in the
Poseidon2 permutation, a line per MSM, inversion and pairing), on
`ecdsar1+transfer_0_recursions+sponsored_fpc` (private-only, 2,503 fields), steps 1–5 only:

| Step                              | Poseidon2 permutations | G1 MSM terms          | Grumpkin MSM terms                           |
| --------------------------------- | ---------------------- | --------------------- | -------------------------------------------- |
| VK hash and hiding Oink           | 532                    | –                     | –                                            |
| Merge                             | 27                     | 16 (12 short scalars) | –                                            |
| ECCVM                             | 211                    | –                     | 5 + 59 + 93 + 26 = 183 (149 distinct points) |
| Joint (Translator, sumcheck, PCS) | 182                    | 97                    | –                                            |
| **Total**                         | **952**                | **113**               | **183**                                      |

- **Pairing checks**: 3, of two pairings each.
- **Field inversions**: 337 in `Fr`, 252 in `Fq`.
- **No point addition or scalar multiplication outside the MSMs.** The joint MSM is 97 terms, not
  the "few hundred" of the requirements.
- **The public inputs are 437 of the 532 permutations** of the first row: Oink absorbs all 1,310 of
  them. A flow with public calls has 2,813, so about 500 more: **about 1,450 permutations**. Every
  other count is the same for both kinds, as the other segments have fixed sizes.

### 2.4 Expected cost

From these counts and the guest's known costs in ZisK:

- **The transcript alone is 10.1 M steps for a private-only proof and about 15.4 M for a public one**
  (952 and about 1,450 permutations at 10.6k steps): 33 and 50 times a simulated `transfer_in_public`
  (0.31 M), and most of one main segment (16.8 M steps). This part is already on the precompile, and
  neither zkVM has a BN254 Poseidon2 precompile, so it is a floor.
- **Grumpkin MSMs** have no curve precompile. With 4-bit windows and shared doublings, 183 terms are
  about 14k affine additions, each one advised inverse and about 5 modular multiplications. Estimate:
  7–14 M steps. This is the least certain number and the first one to measure.
- **G1 MSMs**: about 9k curve additions for 113 terms. On the curve precompiles that is 9k calls and
  little else; before that (milestone 3), each is an affine addition over `Fq` like Grumpkin's.
- **Sumchecks and relations**: tens of thousands of field multiplications, small next to the above.
- **Pairing**: not known for either library; measured in milestone 3.

So a verification is expected to cost a few main segments in ZisK, on the order of 100 times the
public simulation of a transfer, and the hashing of the public inputs and the Grumpkin MSMs are where
to look first.

## 3. Design

### 3.1 Crate and modules

`crates/avm-sim-chonk`, `#![no_std]` with `alloc`, depending on `avm-sim-crypto`. Each file's header
names the bb-ref file and the bb file it follows.

| Module                                                          | From bb-ref                                                                              | Holds                                                                |
| --------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| `verifier.rs`, `proof.rs`                                       | `chonk/verifier.rs`, `chonk/proof.rs`                                                    | the entry points, the five segments, `HidingKernelIo`                |
| `joint.rs`                                                      | `chonk/batched.rs` (`joint_verify`)                                                      | Translator Oink, the joint sumcheck and PCS                          |
| `merge.rs`                                                      | `goblin/merge.rs` (`merge_verify`)                                                       | the merge reduction                                                  |
| `eccvm/`                                                        | `goblin/eccvm/{mod,relations,verifier}.rs`, parts of `prover.rs`, `trace.rs`, `check.rs` | the ECCVM verifier, its relations and fixed VK                       |
| `translator/`                                                   | `goblin/translator/{mod,relations,proof}.rs`                                             | the Translator's relations and pre-sumcheck                          |
| `claim.rs`                                                      | `goblin/ipa.rs` (claim types and batching only)                                          | `TripleIpaClaims`, `TripleIpaClaim`                                  |
| `oink.rs`, `sumcheck.rs`, `relations.rs`, `flavor.rs`, `pcs.rs` | `honk/` (verifier parts)                                                                 | MegaZK Oink, sumcheck verification, relations, Shplemini/Shplonk/KZG |
| `transcript.rs`, `codec.rs`, `vk.rs`                            | `base/`                                                                                  | the transcript, field/point encodings, the VK and its hash           |
| `field.rs`, `group.rs`                                          | `base/field.rs`, `base/group.rs` (traits only)                                           | the field, group and curve traits, implemented for the guest's types |

Not taken: bb-ref's Poseidon2 (the guest's is used), its MSM, field kernels, SRS loading, pools,
the IPA verification and everything on the proving side.

### 3.2 Interface

```rust
pub struct Reduced {
    pub vk_hash: Fr,
    /// The kernel's output: the public inputs without the last 28.
    pub public_inputs: Vec<Fr>,
    pub hiding_kernel_io: HidingKernelIo,
    /// What is left to check with a pairing: one pair once aggregated (milestone 4).
    pub pairing_points: PairingPoints,
    /// The claim and the proof's 70 TripleIPA fields, for whoever checks or accumulates it.
    pub triple_ipa: DeferredTripleIpa,
}

/// Steps 1–5 without the final pairing.
pub fn reduce(vk: &Vk, proof: &[Fr], advisor: &dyn Advisor) -> Result<Reduced, VerifyError>;

/// `reduce` for every proof, then one pairing check for all of them.
pub fn verify_batch(
    proofs: &[(&Vk, &[Fr])],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Vec<Reduced>, VerifyError>;
```

- **A rejected proof is an `Err`**, with the step that failed, natively and in the guest. The guest
  programs panic on it, as they do on a guest error today: a batch with a bad Chonk proof has no
  zkVM proof.
- **Malformed input is an `Err` too**: wrong lengths, a field not below its modulus, a point off
  its curve. bb and bb-ref abort on these; the verdict is the same.
- **Each distinct VK is hashed once per batch** (40 permutations; the protocol has two).

### 3.3 Arithmetic

All arithmetic is `avm-sim-crypto`'s, from the first version. Each type uses the zkVM's precompile
in a guest that has one and software elsewhere, as `Fr` does today, so the host and the guests run
the same verifier code. The verifier names no arkworks type; arkworks stays inside `avm-sim-crypto`
as the software fallback, and in tests as the reference for the new primitives.

- **`Fr`**, as it is: the transcript's field and the joint sumcheck's. What the verifier needs and
  `Fr` lacks (a power, a batched inverse) is added as new functions, without touching the existing
  ones.
- **`Fq`**, new: the BN254 base field with `Fr`'s representation (canonical limbs, the 256-bit
  mod-mul precompile with the other modulus, arkworks' Montgomery multiplication natively, advised
  inverses). It is a new small type on the existing `mul_mod` helpers. `fr.rs` is **not** refactored
  to share code with it, so the AVM's code and step counts stay as they are.
- **Grumpkin**: `Point` gains an addition and a doubling that do not re-check the curve equation on
  every call (points are checked once, when decoded), and scalars in `Fq`.
- **BN254 G1**, new: an affine point over `Fq`. First with the affine formulas and an advised
  inverse on every target, as Grumpkin's `Point` has; `Fq`'s multiplication is already on the
  precompile. Milestone 4 moves addition and doubling to the zkVMs' curve precompiles
  (`syscall_bn254_curve_add`/`_dbl` in ZisK, `syscall_bn254_add`/`_double` in SP1), bound in
  `avm-sim-crypto`'s `zisk.rs` and `sp1.rs` like the existing syscalls.
- **One MSM for both curves**: fixed 4-bit windows with shared doublings, over a small trait with
  `add`, `double` and `neg`. Equal points are merged first (the 59-term MSM has 25 distinct points).
  It handles the cases the precompiles and the affine formulas do not (equal points, opposite points,
  the identity). No threads, no randomness. Window size and signed digits are tuned on the profile.
- **Inversions** (589 per proof) go through the existing `Advisor`.

**The traits stay, reduced.** The shared code (sumcheck, Shplonk, the relations' plumbing) runs over
both fields and both curves, so it remains generic over a field trait (implemented by `Fr` and `Fq`)
and a curve bundle (BN254: `Fr` and G1; Grumpkin: `Fq` and `Point`). They are bb-ref's `FieldLike`,
`GroupLike` and `Curve` without the circuit-only parts and the arkworks bound, and they live in the
verifier crate.

### 3.4 Pairings

```rust
/// `e(p0, [1]₂) · e(p1, [x]₂) == 1`, for the reference string's fixed G2 points.
pub trait KzgPairingCheck {
    fn check(&self, p0: &G1, p1: &G1) -> bool;
}
```

- **The implementer holds the two G2 points**, so `avm-sim-crypto` needs no G2 type. `[x]₂` is the
  128 bytes of bb's `bn254_g2.dat`, embedded as a constant and compared with that file in a test.
- **Implementations**: arkworks on the host (tests and the CLI, behind a host-only feature of the
  verifier crate); `zisklib::pairing_batch_bn254` in the ZisK program;
  `substrate-bn-succinct-rs`'s `pairing_batch` in the SP1 program. The programs pass theirs down, as
  they pass the advisor. Each is exercised by running accepting and rejecting vectors in its zkVM.
- **zisklib's preconditions** are met by construction: the G1 points come out of our own checked
  arithmetic, the G2 points are constants, and an identity G1 point is handled before the call.
- **Aggregation** (milestone 4) is bb's `PairingPoints::aggregate_multiple`, as in bb's recursive
  verifier: a fresh transcript absorbs every pair, and the pairs are combined with short challenges.
  `reduce` aggregates a proof's three pairs; `verify_batch` aggregates the proofs' pairs and checks
  once.

### 3.5 Guest programs and input

- **A second binary, `chonk`, in each program package** (`zisk/program/src/bin/chonk.rs`,
  `sp1/program/src/bin/chonk.rs`), sharing the package's lockfile and dependency builds. `zisk.sh` and
  `sp1.sh` gain `--program chonk`, and `--chonk <proof> <vk>` (repeatable, with `--repeat`) for
  `execute` and `profile`. If either zkVM's build tool does not take two binaries well, the fallback
  is a sibling package.
- **Input**: a frame with the number of proofs, then per proof a frame with the VK and one with the
  proof, both as bb writes them (32 big-endian bytes per field). The guest decodes and range-checks
  them. If decoding shows in the profile, the host pre-converts to limbs.
- **Output**: the program commits a SHA-256 digest of each proof's VK hash and TripleIPA claim. The
  public inputs are returned to the caller inside the guest, where the tx base logic will consume
  them, and are not committed: hashing them again would add up to 940 permutations of cost that the
  final design does not have.
- **`avm-sim` CLI**: a `chonk` command with `verify` (native verdict, VK hash, claim), `extract-vk`
  (from `ivc-inputs.msgpack`, with `avm-sim-wire`'s msgpack reader) and `tamper`.

### 3.6 Test vectors

- **`scripts/gen_chonk_vectors.sh [-o <dir>] [--check-bb]`**: for each pinned flow, proves with the
  local bb, extracts the VK, checks `bb verify` accepts, and writes `<dir>/<flow>/{proof,vk}` and a
  manifest (flow, kernel kind, number of fields, SHA-256 of both files, the repository's commit, the
  date). The default directory is under the ignored `corpus/`.
- **Two vectors are committed** in `testdata/chonk/`: `ecdsar1+transfer_0_recursions+sponsored_fpc`
  (private-only) and `ecdsar1+transfer_0_recursions+private_fpc` (public). The tests always run on
  them, and on a whole generated directory when `AVM_SIM_CHONK_VECTORS_DIR` names one, as the corpus
  tests do with theirs.
- **Tampered variants** are made by one function in `avm-sim-tests`, from the segment layout: for
  each of the four segments the verifier reads (hiding Oink, merge, ECCVM, joint), a bit flipped in a commitment and one in a scalar, where the segment has
  both; a kernel public input changed; a `HidingKernelIO` field changed; the other kind's VK. Low
  bits are flipped, so the value stays a valid field and the rejection comes from a check and not
  from decoding; one more variant per proof sets a high bit to cover decoding.
- **bb is the oracle for the variants**: `--check-bb` writes each variant with `avm-sim chonk
  tamper` and requires `bb verify` to reject it. It runs when the vectors are regenerated.
- **The TripleIPA segment is left out of the tests.** The verifier checks its length and passes it
  through unread, so a flip there cannot be seen and no variant flips it: requirement 2's "each of
  the five segments" is met for four. The returned claim is not tested either (section 7).

## 4. Milestones

### Milestone 1: test vectors

1. `avm-sim chonk extract-vk` and `tamper`; the segment layout (lengths from bb-ref's `proof.rs`).
2. `gen_chonk_vectors.sh`, with bb under `systemd-run` limits.
3. Generate all 11; commit the two of section 3.6.

**Done when** bb accepts the 11 proofs and rejects every variant of each, and the scratchpad's bb-ref
gives the same verdicts.

### Milestone 2: native

1. **Primitives** in `avm-sim-crypto` (section 3.3): `Fq`, Grumpkin's unchecked addition, doubling
   and `Fq` scalars, G1 with the affine formulas, the MSM. Each is tested against arkworks, as
   `grumpkin.rs` is today.
2. **Extract** (section 3.1) onto those types, with the traits reduced as the code is copied.
   Asserts on input become errors.
3. **The host's pairing check** on arkworks.
4. **Tests** in `avm-sim-tests`: every vector accepted, every variant rejected.
5. **`avm-sim chonk verify`.**

There is no stage where bb-ref's code runs unchanged, so a disagreement with bb is found by
comparison: the instrumented bb-ref of the scratchpad prints each challenge and each step's outputs,
and the first value that differs locates the mistake. The same run prints bb-ref's TripleIPA claim,
which is compared once by hand with ours for the two committed vectors; no test keeps that
comparison.

**Done when** `cargo test` passes with all 11 vectors, `cargo fmt` and clippy are clean for the
workspace, and the corpus parity tests are unchanged.

### Milestone 3: in the guests, first number

1. The `chonk` binaries, the host tools' options, the input framing.
2. The programs' pairing checks, on zisklib and on `substrate-bn-succinct-rs`. If either library
   holds this up, that guest's first number uses arkworks' pairing behind the same trait.
3. `execute` both committed vectors and one rejecting variant of each in ZisK and SP1; the verdicts
   and digests equal the native ones.
4. Steps, cycles and `zisk.sh profile` for the private-only and the public proof. The profile's
   AVM-specific breakdown (`Machine::step`) is skipped for this program.

**Done when** both guests give the native verdicts and the first numbers are in the report. Two
guest builds per zkVM are planned for this milestone.

### Milestone 4: the remaining precompiles and tuning

In the order of expected gain, each step one commit and one guest build per zkVM, measured before the
next:

1. G1's addition and doubling on the curve precompiles.
2. Pairing aggregation, per proof and per batch.
3. Tuning from the profile: the MSM's window size and signed digits, batched inversion, the input
   decoding.

Then the final measurements of section 5.

**Done when** the guests use no software BN254 arithmetic, all tests pass, and the AVM corpus gives
the same results and step counts as before the work (`zisk.sh corpus` and `sp1.sh corpus` against the
CSVs taken at the start).

## 5. Measurements and the report

Execution only: nothing is proved until the user asks.

- **Per verification** (requirement 8): ZisK steps and SP1 cycles for the two committed vectors,
  after milestone 3 and after each step of milestone 4, in one table; the ZisK profile by function
  after milestones 3 and 4.
- **Batches**: steps and cycles for 1, 4 and 16 copies of the same proof (`--repeat`), which shows
  what one pairing per batch saves per proof. All runs use `--no-dma` in ZisK.
- **Operation counts** (requirement 10): Poseidon2 permutations, MSM terms and curve operations per
  curve, inversions per field and pairings, from counters in the verifier under a `stats` feature
  (native only), and precompile calls by kind from ziskemu's statistics. `Fr`'s own operations are
  not instrumented, so the AVM's code is untouched.
- **Comparison**: steps per transaction of a verification against the AVM simulation's, for a
  transfer (0.31 M steps), and the number of main segments those steps would fill (16.8 M each).
- **Not measured now** (requirement 9): proof time, segments by kind and memory of a ZisK proof. The
  report says so, and the programs and scripts are left ready for `zisk.sh prove --program chonk`.
- **The report** is `CHONK_VERIFIER_REPORT.md`, untracked. It ends with what would
  pay off next: where the remaining steps are and which precompile, if any, would remove them.

## 6. Keeping in step with bb

- **The pin is recorded** in the crate's README and in a constant: the aztec-packages commit whose
  Chonk format the verifier matches (today `764fd575e2`, the last commit to touch
  `barretenberg/cpp/src/barretenberg`), and the bb-ref commit it was extracted from (`acae7e3`).
- **Regenerating shows a format change**: `gen_chonk_vectors.sh` proves with the current bb, and the
  tests run on its output, so a change in bb's proof, relations or transcript fails them. The
  committed vectors alone cannot show it, since they do not change with bb. The script is run by
  hand.
- **Porting a change**: because files and functions keep bb-ref's names, a bb-ref commit that
  follows a bb change is applied by diffing its verify-path files.

## 7. Risks

- **The cost may answer the question with "no".** The transcript's floor is 10–15 M ZisK steps per
  proof before any curve work. The work is still worth finishing to milestone 4, since the report's
  purpose is that number and its breakdown.
- **Extraction and new arithmetic land together.** Milestone 2 changes bb-ref's code and what it
  computes with at once, so a wrong verdict could come from either. The primitives are tested
  against arkworks before the verifier uses them, and the instrumented bb-ref gives the intermediate
  values to compare.
- **The returned TripleIPA claim is untested.** Its batching (two Grumpkin MSMs and two sums) is
  not absorbed by the transcript, so a mistake there changes no verdict and fails no test. It is
  compared by hand with bb-ref's once in milestone 2, and stays unprotected until the IPA check is
  built. Its cost (the 93-term and 26-term MSMs) is part of every measurement all the same.
- **The Grumpkin MSM estimate is wide** (7–14 M steps). If it dominates, the options are signed
  digits, larger windows for the 93-term MSM, and asking for a Grumpkin precompile; the profile
  decides.
- **The curve precompiles are incomplete additions** with preconditions (distinct, non-identity,
  canonical points). The MSM must route the exceptional cases itself, and a test must cover each on
  both zkVMs.
- **zisklib is alpha** and its pairing is trusted as a library. Its result is compared with
  arkworks' on the vectors' own pairing inputs, accepting and rejecting, inside the guest.
- **Three toolchains** (1.89, ZisK's 1.99-dev, SP1's 1.96-dev) and the workspace's lints (`unsafe`
  forbidden, clippy) apply to about 8k imported lines written for 1.91 and bb-ref's own lints.
- **The extracted copy drifts from bb-ref.** Reducing the traits is the largest departure; it is
  kept to the two trait files and the bounds that name them.

## 8. Order of commits

One change per commit, `feat(avm-sim-rs): ...` unless noted:

1. `chonk extract-vk` and `tamper` in the CLI.
2. `gen_chonk_vectors.sh`; then `test(avm-sim-rs)`: the two committed vectors.
3. `Fq`; Grumpkin's unchecked operations and `Fq` scalars; G1; the MSM (one commit each).
4. `avm-sim-chonk`: the extracted verifier, with the host's pairing check and its accept and reject
   tests.
5. `chonk verify` in the CLI.
6. The `chonk` binary, its pairing check and the host options for ZisK; the same for SP1.
7. Milestone 4's steps 1 to 3, one commit each.
8. The `stats` feature.

The plan, the report and the requirements stay untracked.
