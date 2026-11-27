# Chonk verifier in the zkVM guest: report

Results of `CHONK_VERIFIER_PLAN.md`, 2026-11-19. The summary and final numbers come first; the
sections after them record each milestone, and the log what was done when.

## Status

| Milestone                          | State |
| ---------------------------------- | ----- |
| 1. Test vectors                    | done  |
| 2. Native verifier                 | done  |
| 3. In the guests, first number     | done  |
| 4. Remaining precompiles, tuning   | done  |

## Summary

- **A Chonk verifier runs in both guests and agrees with bb.** `crates/avm-sim-chonk`, extracted
  from bb-ref, verifies a Chonk proof up to its TripleIPA claim (the hiding kernel's Oink, the
  merge, the ECCVM, the joint MegaZK + Translator proof, and the pairing check). It accepts all 11
  pinned flows natively; in ZisK and SP1 it accepts both committed proofs with a digest equal to the
  native run's, and panics with the native reason on tampered ones. Its 69 transcript challenges
  and its TripleIPA claim equal bb-ref's.
- **One verification costs 20.6 M ZisK steps (private-only) or 26.5 M (public)**, and 18.3 M per
  proof in a batch of 16, where one pairing check serves the whole batch. That is about one ZisK
  main segment (16.8 M) per transaction. SP1: 41.0 M and 57.6 M cycles, 38.7 M per proof in a
  batch of 16.
- **Against the AVM**: a token transfer simulated in a batch is about 0.31 M steps, so verifying
  its client proof costs about 60 times its public simulation.
- **Half of it is Poseidon2** (9.8 M steps, 880 permutations, 437 of them for the public inputs)
  and **a quarter the ECCVM's Grumpkin MSMs** (5.7 M), neither of which has a precompile in either
  zkVM. With a BN254 Poseidon2 precompile and a Grumpkin curve precompile, a verification would be
  about 6 M steps.
- **Not done**: the TripleIPA check (out of scope; estimate below), proving (execution only, as
  decided), and anything for CI.

## Final numbers

ZisK `--no-dma` steps and SP1 cycles (executor with profiling), `HEAD` = `28247b9fd6`. Digests equal
to the native run's in every run.

| | ZisK steps | ZisK main segments | SP1 cycles |
| --- | --- | --- | --- |
| private-only proof, alone | 20,622,369 | 1.23 | 41,018,375 |
| public proof, alone | 26,456,093 | 1.57 | 57,565,342 |
| private-only, batch of 4 | 75,010,338 (18.75 M per proof) | 4.5 | 156,627,855 (39.2 M per proof) |
| private-only, batch of 16 | 292,297,895 (18.27 M per proof) | 17.4 | 618,562,321 (38.7 M per proof) |

- **A public proof costs 5.8 M steps more** than a private-only one: its 1,503 more public inputs
  are 501 more Poseidon2 permutations at 11.7k steps. Everything else has fixed sizes.
- **A batch shares the pairing check** (about 1.4 M steps) and the VK's hash (40 permutations):
  the marginal proof costs about 18.1 M steps.

### Operations per verification (`avm-sim chonk verify`, the `stats` feature)

| | private-only | public |
| --- | --- | --- |
| Poseidon2 permutations | 880 | 1,381 |
| G1 MSMs (terms) | 4 (119) | 4 (119) |
| Grumpkin MSMs (terms) | 4 (183) | 4 (183) |
| G1 additions and doublings (precompile calls in the guests) | 6,319 | 6,295 |
| Grumpkin affine additions and doublings (one advised inverse each) | 8,417 | 8,467 |
| field inversions outside the MSMs | 35 `Fr`, 7 `Fq` | 35 `Fr`, 7 `Fq` |
| pairing checks (two pairings each) | 1 | 1 |

The 880 permutations: 40 for the VK's hash, 437 for the public inputs (private-only), the rest for
the transcript's other rounds, and 8 for aggregating the pairing points.

### Where the steps go (`zisk.sh profile --program chonk`, private-only, 20.6 M steps)

| Part | Steps | Share |
| --- | --- | --- |
| Poseidon2 permutations (880) | 9.8 M | 48% |
| Grumpkin MSMs: 8.4k affine additions (about 540 steps each, with their advised inverse) and the MSM loop | 5.7 M | 28% |
| G1 MSMs: 6.3k precompile calls and the MSM loop | 1.35 M | 7% |
| One pairing check (zisklib) | 1.4 M | 7% |
| `memcpy`, `memset`, `memcmp` | 1.3 M | 6% |
| Everything else (relations, sumcheck, PCS scalars, decoding) | 0.8 M | 4% |

### What would pay off next

1. **A BN254 Poseidon2 precompile** (ZisK's `poseidon2` is over Goldilocks): about 9.5 M steps of
   the 20.6 M, more for public proofs. Nothing in software comes close: the permutation is
   already on `ARITH256_MOD` at 10.6k steps.
2. **A Grumpkin addition precompile** (a short Weierstrass addition modulo the BN254 scalar field,
   as ZisK and SP1 have for BN254's G1): about 5 M steps. In software, the remaining options are
   a batch-affine bucket method for the 93-term MSM (inverses shared across additions) and cutting
   the copies around each addition (`memcpy` is 1 M steps).
3. **Larger batches**, which share the pairing check: 1.4 M steps per batch.

### The TripleIPA side (estimate, not measured)

- **Reducing each proof's claim and merging it into an accumulator**, as the rollup circuits do:
  a 16-round IPA transcript (about 30 permutations, 0.3 M steps) and a Grumpkin MSM of about 33
  terms (about 0.6 M steps at today's cost per addition), plus small MSMs to combine claims: about
  1 to 2 M steps per transaction, 5–10% of a verification. The merged IPA proof would be advice
  from the host, checked by the guest.
- **The final check**, once per batch: an MSM over the 2^16 Grumpkin reference-string points with
  full-size scalars, about 1.5 M curve additions with Pippenger. At today's 540 steps per affine
  addition that is about 800 M steps; with a batch-affine bucket method and the additions on the
  multiply-add precompile, perhaps 250–300 M. Amortized over a batch of 72 transactions, 3.5–4 M
  steps each. It also needs the 4 MB reference string in the guest (embedded, or input checked
  against a hash for about 5 M steps). A Grumpkin precompile would shrink it the most.

### The AVM guests at `HEAD` (requirement 7)

`zisk.sh corpus --no-dma` and `sp1.sh corpus` on the 64-input corpus with the AVM programs built at
`HEAD`: 64/64 equal to the native guest in both, 135.1 M steps and 185.5 M cycles. A build at the
commit before this work (`bb4d6e6860`) was not made, at the user's request. The latest earlier ZisK
run (15:44, before two guest commits at 16:02 and 16:32) has the same AVM instruction counts,
revert codes and `ARITH256_MOD` calls on every input, and 0.47% more steps in total (per input,
−14k to +31k). None of this work's changes is on the AVM program's code paths: `avm-sim-crypto`
gained types and functions without changing existing ones, and the programs' advisors moved to
modules unchanged. The bare-metal AVM guest's `.text` (`check_embedded.sh`, riscv32) is 281,476
bytes both after the verifier crate was added and at `HEAD`, after all of milestone 4's changes to
`avm-sim-crypto` (not measured before the work).

## Changes to the plan

- **Less on tampering** (the user): rejection is tested natively on a few variants made in code (a
  flipped scalar in the merge, ECCVM and joint segments, a changed public input, a negated
  commitment, the other kind's VK, malformed input) and in the guests on one variant per vector.
  No `avm-sim chonk tamper` command; bb is not run on the variants.
- **Commit order**: `Fq` and the curve arithmetic came before the CLI and the vectors; the `stats`
  feature came with the crate, as the CLI prints the counts.
- **Milestone 4, step 3** was measured twice: the first version made both zkVMs slower (see below)
  and was fixed before committing.
- **SP1's host script** gained a `chonk-execute` command (execution only); `zisk.sh` takes
  `--program chonk` for `build`, `execute`, `profile` and `prove`.
- **No pre-work AVM baseline build** (the user): the AVM corpus was run at `HEAD`.

## Test vectors

`scripts/gen_chonk_vectors.sh` proved all 11 pinned flows with the local bb (43 s for all, under
systemd-run limits), extracted the VKs with `avm-sim chonk extract-vk`, and `bb verify` accepted
each; the scratchpad's bb-ref accepts all 11 too. Two VKs: one for the four private-only flows, one
for the seven public ones.

| Kind         | Flows | Proof fields | Public inputs (kernel output + 28) |
| ------------ | ----- | ------------ | ---------------------------------- |
| private-only | 4     | 2,503        | 1,310 (1,282 + 28)                 |
| public       | 7     | 4,006        | 2,813 (2,785 + 28)                 |

Committed in `avm-simulator-rs/testdata/chonk/` (216 KB): `ecdsar1+transfer_0_recursions+sponsored_fpc`
(private-only) and `ecdsar1+transfer_0_recursions+private_fpc` (public).

## Native verifier

`crates/avm-sim-chonk` (6.4k lines with tests), extracted from bb-ref `acae7e3`. It accepts all 11
vectors (with `AVM_SIM_CHONK_VECTORS_DIR=corpus/chonk`) and rejects, on both committed vectors, a
flipped scalar in the merge, ECCVM and joint segments, a changed kernel public input, a commitment
replaced by its negation, the other kind's VK, and truncated or non-canonical input.

- **Agreement with bb-ref**: with the `trace` feature, all 69 transcript challenges of each committed
  vector equal bb-ref's (bb-ref's other 20 are the TripleIPA's). The TripleIPA claim (three
  commitments, three evaluations, the univariate challenge), which no check covers, equals bb-ref's
  on both, compared once by hand. The three pairing checks pass on arkworks.
- **It passed on its first run**, so the comparison above is what shows it computes what bb does,
  rather than only accepting.
- **Native time** (`avm-sim chonk verify`, release, one core, inverses computed in place with
  arkworks): 0.14 s private-only, 0.17 s public at milestone 2; 0.10 s for either after milestone 4.
  bb takes 0.13 s with the TripleIPA check.

### Operations per verification at milestone 2 (from `avm-sim chonk verify`)

| | private-only | public |
| --- | --- | --- |
| Poseidon2 permutations | 872 | 1,373 |
| G1 MSMs (terms) | 2 (113) | 2 (113) |
| Grumpkin MSMs (terms) | 4 (183) | 4 (183) |
| G1 affine additions and doublings | 8,403 | 8,406 |
| Grumpkin affine additions and doublings | 11,789 | 11,844 |
| field inversions outside the MSMs | 339 `Fr`, 235 `Fq` | 339 `Fr`, 235 `Fq` |
| pairing checks | 3 | 3 |

The plan's 952 permutations for the private-only proof were bb-ref's, which hashes the VK twice
(once in `chonk_verify`, once in Oink): 952 − 2 × 40 = 872. Each affine addition takes one advised
inverse: 20.2k inverses in the MSMs and 574 elsewhere.

## In the guests

A `chonk` binary in each program package (`zisk/program/src/bin/chonk.rs`,
`sp1/program/src/bin/chonk.rs`) reads the number of proofs, then each VK and proof as bb writes
them, verifies them with `avm_sim_chonk::batch::verify_encoded` and commits a SHA-256 digest of each
proof's VK hash and TripleIPA claim, which the host tools compare with a native run's.
`zisk.sh {build,execute,profile,prove} --program chonk --chonk <dir>...` and
`sp1.sh execute --program chonk --chonk <dir>...` run it. ZisK builds each program alone
(`cargo-zisk build --bin`); SP1's build script builds and embeds both.

### First numbers (milestone 3: field multiplications on the precompiles, everything else software)

ZisK, `--no-dma`, one proof per run:

| Proof | Steps | Main segments (16.8 M) | `arith256_mod` | Fp2 ops (pairing) | Free calls | Digest |
| --- | --- | --- | --- | --- | --- | --- |
| private-only | 29,759,950 | 1.8 | 571,204 | 81,828 | 21,570 | equal |
| public | 35,616,326 | 2.1 | 836,966 | 81,828 | 21,628 | equal |

SP1 (`sp1.sh execute --program chonk`, executor with profiling):

| Proof | Cycles | `UINT256_MUL` | BN254 Fp/Fp2 (pairing) | Digest |
| --- | --- | --- | --- | --- |
| private-only | 49,904,497 | 537,808 | 172,383 | equal |
| public | 66,464,259 | 785,534 | 172,383 | equal |

In both zkVMs, both tampered proofs (a flipped merge evaluation) make the program panic with the
native verifier's reason (`Rejected("merge")`).

### Where the steps go (ZisK profile, milestone 3)

`zisk.sh profile --program chonk`; the private-only proof (29.8 M steps), with ziskemu's per-call
counts from the public one:

| Part | Steps | Share | Per call |
| --- | --- | --- | --- |
| Poseidon2 permutations (872) | 9.7 M | 33% | 10.6k per permutation |
| Grumpkin affine additions and doublings (11.8k) | 6.7 M | 23% | 571 per addition |
| G1 affine additions and doublings (8.4k) | 4.8 M | 16% | 571 per addition |
| Pairing checks (3, zisklib) | 6.1 M (with their `memcpy`) | 20% | 2.04 M per check |
| Everything else (relations, sumcheck, PCS scalars, decoding) | about 2 M | 7% | |

- **An affine addition costs 571 steps**, of which the four field multiplications and the advised
  inverse's free call are a minority: most are the six software additions and subtractions
  (arkworks' Montgomery add/sub with its carry chains: `sbb`/`adc` alone are 3.7 M steps) and the
  copying around them. The multiplications are already on `ARITH256_MOD`.
- **A pairing check is 2.04 M steps**, about a fifth of a proof's Poseidon2: three of them cost
  more than all the G1 arithmetic.
- **The ECCVM's Grumpkin MSMs** (5.8 M steps in `TripleIpaClaims::batch` alone, the 93- and
  26-term MSMs) are the second largest item after the transcript, as the plan expected.

The difference between the two kinds, 5.86 M steps, is the 501 more Poseidon2 permutations of the
public inputs (11.7k steps each, as the 265k more `arith256_mod` calls are 529 per permutation).
For a sense of scale: a simulated `transfer_in_public` is 0.31 M steps, so verifying its client
proof costs about 100 times the public simulation.

## Milestone 4: precompiles and tuning

Each step one guest build per zkVM, measured on the two committed vectors (ZisK `--no-dma` steps,
SP1 cycles), digests equal to the native ones throughout.

| Step | ZisK private-only | ZisK public | SP1 private-only | SP1 public |
| --- | --- | --- | --- | --- |
| milestone 3 | 29,759,950 | 35,616,326 | 49,904,497 | 66,464,259 |
| 1. G1 on the curve precompiles | 25,398,465 | 31,256,430 | 44,421,985 | 60,984,016 |
| 2. one aggregated pairing check | 21,448,324 | 27,305,759 | 42,072,908 | 58,635,793 |
| 3a. wNAF MSM, fused Grumpkin formulas, batched inverses (reverted in part) | 24,391,947 | – | 47,550,873 | 64,121,266 |
| 3b. step 3a fixed: sparse wNAF, fused formulas in ZisK only | 20,622,369 | 26,456,093 | 41,018,375 | 57,565,342 |

- **Step 1** removes 4.4 M steps: 8.4k G1 additions at 571 steps become precompile calls
  (`bn254_curve_add` 7,786, `bn254_curve_dbl` 617). The identity and equal/opposite points are
  routed in software before the call.
- **Step 2** removes 3.95 M steps in ZisK, 2.35 M cycles in SP1: one pairing check instead of
  three, for 8 more permutations and two 3-term G1 MSMs. In a batch the one check is shared: a
  private-only proof costs 19.6 M steps in a batch of 4 and 19.1 M in a batch of 16 (305.5 M for
  16).
- **Step 3a made it worse** (+2.9 M steps, +5.5 M cycles) although it cut the curve additions by
  29% and the inversions outside the MSMs from 574 to 42. The profile showed why: the wNAF digits
  were computed bit by bit into a dense array (2.2 M steps), the loop's `k != [0; 4]` compiled to
  a `memcmp` call per bit (2.1 M), and the main loop looked at every term's digit at every bit.
  The fused Grumpkin formulas (each as one `ARITH256_MOD` multiply-add on unreduced operands)
  saved only about 5% per addition in ZisK, and need two calls each in SP1, whose precompile has
  no addend. Fixed in step 3b: digits computed sparsely (runs of zeros skipped with
  `trailing_zeros`), sorted by bit so the loop visits only non-zero digits, and the fused formulas
  kept for ZisK only.
- **Step 3b** gives 0.83 M steps and 1.05 M cycles over step 2: the 29% fewer curve additions
  (G1 6.3k, Grumpkin 8.4k) and the 532 fewer advised inverses, less the wNAF's own work.

## Log

### 2026-11-19
- Milestone 4 commits: G1 on the curve precompiles; one aggregated pairing check; the wNAF MSM,
  ZisK's fused Grumpkin formulas and batched PCS inversions. Final runs: batches of 4 and 16 in
  both zkVMs, the ZisK profile, both AVM corpora at `HEAD`.
- Milestone 3 commits: the batch module (decode, verify, digest) with the G2 constants; the ZisK
  program and host options; the SP1 program, its host command and `sp1.sh --program chonk`. One
  ZisK and one SP1 build for the first numbers, one more ZisK build for the profile.

- Milestone 2 commits: borrowed-operand operators for `Fr` and `Fq` (the ported code keeps
  bb-ref's `x * &y` form); the verifier crate with its tests; `avm-sim chonk verify`. The `stats`
  feature (planned last) came with the crate, as the CLI prints the counts.
- Design points of the port: the transcript reads each segment in place and reuses one round
  buffer; MegaZK's layout is written out (bb-ref derives it with hash sets); the Poseidon2 quad
  constants are derived once per verification (3 advised inverses), the other constants (1/2,
  1/7, the cube root, the ECCVM offset generator, the Translator's limb constants) are `const`s
  checked by tests; only the committed sumcheck is kept.
- Milestone 1 commits: `Fq`; G1, Grumpkin's unchecked operations and the MSM (one commit, as G1 and Grumpkin
  implement the MSM's point trait); `chonk extract-vk`; `gen_chonk_vectors.sh`; the two vectors.
  The primitives are tested against arkworks (sums, doubling, identity, opposite points, MSMs with
  repeated and cancelling terms).
- Read bb-ref's verify path (`acae7e3`). Built an instrumented bb-ref in the scratchpad that prints
  every transcript read (offset, length, label) and every challenge, to compare the port against.
- Segment layout of a private-only proof (`ecdsar1+transfer_0_recursions+sponsored_fpc`, 2,503
  fields), from the trace:

  | Segment     | Fields                 | First commitment               | First scalar            |
  | ----------- | ---------------------- | ------------------------------ | ----------------------- |
  | hiding Oink | 1,310 PIs + 48         | `w_l` at PI count              | (public inputs)         |
  | merge       | 41                     | `MERGED_TABLE_0` at 0          | `LEFT_TABLE_EVAL_0` at 20 |
  | ECCVM       | 556                    | `Gemini:masking_poly_comm` at 0 | `Libra:Sum` at 180 (an `Fq` as two limbs) |
  | TripleIPA   | 70                     | (own transcript)               |                         |
  | joint       | 478                    | `Gemini:masking_poly_comm` at 0 | `Libra:Sum` at 52       |
